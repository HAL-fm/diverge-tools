//! `canonical-json` — the bytes a signature covers.
//!
//! Rule `reliquary.canonical/v1`, specified in reliquary `docs/canonicalization.md` and implemented
//! in Python in loom `scripts/validate.py` (`canonical_bytes`). This crate is the Rust port that
//! every signing tool in the toolkit shares, so two tools signing the same document agree on its
//! bytes without either one asking the other.
//!
//! The rule, restated:
//!
//! 1. Fields named in [`SIGNATURE_FIELDS`] are removed — a signature cannot be inside what it signs.
//! 2. Timestamps are normalised: an aware timestamp becomes UTC with a trailing `Z`, a naive one is
//!    written as it is, with no zone invented for it.
//! 3. The document is serialised as JSON with sorted keys, compact separators, UTF-8, no trailing
//!    newline.
//!
//! Two refusals keep step 3 *exactly* RFC 8785 rather than approximately so: **floats are
//! refused** (JCS's number formatting is not Python's), and **non-ASCII object keys are refused**
//! (JCS orders keys by UTF-16 code unit, Python by code point). Both are errors, not warnings: a
//! verifier must never silently canonicalise something the signer canonicalised differently.
//!
//! # Typed timestamps
//!
//! Python gets timestamps "for free" because YAML turns an unquoted scalar into a `datetime` object
//! and `canonical_bytes` normalises whatever is a `datetime`. A Rust loader that keeps every YAML
//! scalar as a `String` loses that distinction, and then two things that Python canonicalises
//! differently — an unquoted `2026-09-22T12:00:00+02:00` and a quoted `"2026-09-22T12:00:00+02:00"`
//! — would collapse into one form here and break byte agreement across implementations.
//!
//! So the loader must say what it typed: [`Value::Timestamp`] and [`Value::Date`] are the variants
//! a YAML adapter produces for unquoted scalars, and [`crate::canonical_bytes`] normalises them the
//! way the Python does. [`Value::Text`] is a string and is never touched. Keeping the distinction
//! in the type is what makes the port faithful instead of approximately faithful.
//!
//! # Example
//!
//! ```
//! use canonical_json::{Kind, Value, canonical_string, from_json};
//!
//! // Keys are sorted and the separators are compact, whatever order they arrived in.
//! let document = from_json(r#"{"b": "second", "a": "first"}"#).expect("valid JSON");
//! assert_eq!(
//!     canonical_string(&document).expect("canonical"),
//!     r#"{"a":"first","b":"second"}"#
//! );
//!
//! // A signature cannot be inside what it signs: the field is removed first.
//! let mut signed = document.clone();
//! if let Value::Object(map) = &mut signed {
//!     map.insert(
//!         "storage".to_owned(),
//!         Value::object([("signed_manifest", Value::Text("a tag".to_owned()))]),
//!     );
//! }
//! assert_eq!(
//!     canonical_string(&signed).expect("canonical"),
//!     r#"{"a":"first","b":"second","storage":{}}"#
//! );
//!
//! // A timestamp the loader typed is normalised to UTC with a trailing Z.
//! let stamp = Value::Timestamp("2026-09-22T12:00:00+02:00".to_owned());
//! assert_eq!(
//!     canonical_string(&stamp).expect("canonical"),
//!     "\"2026-09-22T10:00:00Z\""
//! );
//!
//! // A float is refused rather than formatted, and the refusal names where it was.
//! let float = from_json(r#"{"n": 1.5}"#).expect("valid JSON");
//! let refused = canonical_string(&float).expect_err("a float is refused");
//! assert_eq!(refused.path(), "root.n");
//! assert!(matches!(refused.kind(), Kind::FloatRefused(_)));
//! ```

use std::collections::BTreeMap;
use std::fmt::{self, Write as _};

/// The rule this crate implements.
pub const CANONICAL_RULE: &str = "reliquary.canonical/v1";

/// Root-relative paths removed from the document before it is canonicalised.
pub const SIGNATURE_FIELDS: &[&[&str]] = &[&["storage", "signed_manifest"]];

/// A JSON value as the rule understands it, plus the two typed scalars a YAML loader can produce.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// `null`.
    Null,
    /// `true` / `false`.
    Bool(bool),
    /// An integer that fits in `i64`.
    Integer(i64),
    /// An integer above `i64::MAX`, written verbatim rather than refused (Python has no such limit).
    UInteger(u64),
    /// A float. Parsed so the refusal can carry a path, never canonicalised.
    Float(f64),
    /// A string. Written as it is.
    Text(String),
    /// A timestamp the loader typed from an unquoted scalar, in whatever form the source wrote.
    Timestamp(String),
    /// A date the loader typed from an unquoted scalar (`YYYY-MM-DD`).
    Date(String),
    /// A list, in order.
    Array(Vec<Value>),
    /// An object. `BTreeMap` because the rule sorts keys, and for ASCII keys byte order is the
    /// order the rule names.
    Object(BTreeMap<String, Value>),
}

impl Value {
    /// Build an object from an iterator of pairs.
    pub fn object<I, K>(pairs: I) -> Self
    where
        I: IntoIterator<Item = (K, Value)>,
        K: Into<String>,
    {
        Self::Object(pairs.into_iter().map(|(k, v)| (k.into(), v)).collect())
    }

    /// Borrow the object as a map, if it is one.
    #[must_use]
    pub fn as_object(&self) -> Option<&BTreeMap<String, Value>> {
        match self {
            Self::Object(map) => Some(map),
            _ => None,
        }
    }
}

/// Why a document cannot be canonicalised.
#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    /// A float was present. The rule excludes the type rather than approximate JCS number text.
    FloatRefused(f64),
    /// An object key was not ASCII.
    NonAsciiKey(String),
    /// A scalar the loader typed as a timestamp is not one.
    NotATimestamp(String),
    /// A scalar the loader typed as a date is not one.
    NotADate(String),
    /// The input was not JSON.
    Unparseable(String),
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FloatRefused(v) => write!(
                f,
                "float {v:?} is not permitted in a canonical document: JCS number formatting is \
                 not Python's, so the rule excludes the type instead of approximating it"
            ),
            Self::NonAsciiKey(k) => write!(
                f,
                "object key {k:?} is not ASCII: JCS orders keys by UTF-16 code unit and Python by \
                 code point, and the rule admits only ASCII keys rather than being silently \
                 order-dependent"
            ),
            Self::NotATimestamp(v) => write!(f, "{v:?} is not a timestamp the rule can normalise"),
            Self::NotADate(v) => write!(f, "{v:?} is not a date the rule can normalise"),
            Self::Unparseable(e) => write!(f, "input is not JSON: {e}"),
        }
    }
}

/// A refusal, naming where in the document it happened.
#[derive(Debug, Clone, PartialEq)]
pub struct Error {
    path: String,
    kind: Kind,
}

impl Error {
    fn new(path: &str, kind: Kind) -> Self {
        Self {
            path: path.to_owned(),
            kind,
        }
    }

    /// The dotted path to the offending value, starting at `root`.
    #[must_use]
    pub fn path(&self) -> &str {
        &self.path
    }

    /// What was wrong with it.
    #[must_use]
    pub fn kind(&self) -> &Kind {
        &self.kind
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.path, self.kind)
    }
}

impl std::error::Error for Error {}

/// Load a document from JSON.
///
/// Floats are *kept* at load time so the refusal can name their path; they fail in
/// [`canonical_bytes`]. A YAML adapter should build [`Value`] directly and set
/// [`Value::Timestamp`] / [`Value::Date`] for unquoted scalars.
pub fn from_json(text: &str) -> Result<Value, Error> {
    let parsed: serde_json::Value = serde_json::from_str(text)
        .map_err(|e| Error::new("root", Kind::Unparseable(e.to_string())))?;
    Ok(from_serde(&parsed))
}

fn from_serde(value: &serde_json::Value) -> Value {
    match value {
        serde_json::Value::Null => Value::Null,
        serde_json::Value::Bool(b) => Value::Bool(*b),
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Value::Integer(i)
            } else if let Some(u) = n.as_u64() {
                Value::UInteger(u)
            } else {
                Value::Float(n.as_f64().unwrap_or(f64::NAN))
            }
        }
        serde_json::Value::String(s) => Value::Text(s.clone()),
        serde_json::Value::Array(items) => Value::Array(items.iter().map(from_serde).collect()),
        serde_json::Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, v)| (k.clone(), from_serde(v)))
                .collect(),
        ),
    }
}

/// The canonical form of a document, as a [`Value`].
///
/// # Errors
/// Any refusal named in [`Kind`].
pub fn canonical(value: &Value) -> Result<Value, Error> {
    let stripped = strip(value, &mut Vec::new());
    normalise(&stripped, "root")
}

/// The bytes a signature over this document covers.
///
/// # Errors
/// Any refusal named in [`Kind`].
pub fn canonical_bytes(value: &Value) -> Result<Vec<u8>, Error> {
    let normal = canonical(value)?;
    let mut out = String::new();
    write_value(&mut out, &normal)?;
    Ok(out.into_bytes())
}

/// The same bytes as [`canonical_bytes`], as a `String` (they are always UTF-8).
///
/// # Errors
/// Any refusal named in [`Kind`].
pub fn canonical_string(value: &Value) -> Result<String, Error> {
    let normal = canonical(value)?;
    let mut out = String::new();
    write_value(&mut out, &normal)?;
    Ok(out)
}

/// `hex(sha256(canonical_bytes))`, which is what a manifest cites.
///
/// # Errors
/// Any refusal named in [`Kind`].
pub fn canonical_sha256(value: &Value) -> Result<String, Error> {
    use sha2::{Digest, Sha256};
    let bytes = canonical_bytes(value)?;
    let digest = Sha256::digest(&bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        let _ = write!(out, "{byte:02x}");
    }
    Ok(out)
}

// --- step 1: a signature cannot be inside what it signs -----------------------

fn is_signature_field(trail: &[&str], key: &str) -> bool {
    SIGNATURE_FIELDS.iter().any(|field| {
        field.len() == trail.len() + 1
            && field[..trail.len()] == *trail
            && field[trail.len()] == key
    })
}

fn strip<'a>(value: &'a Value, trail: &mut Vec<&'a str>) -> Value {
    match value {
        Value::Object(map) => {
            let mut out = BTreeMap::new();
            for (key, item) in map {
                if is_signature_field(trail, key) {
                    continue;
                }
                trail.push(key);
                out.insert(key.clone(), strip(item, trail));
                trail.pop();
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(|item| strip(item, trail)).collect()),
        other => other.clone(),
    }
}

// --- step 2: types the rule permits, or a refusal ----------------------------

fn normalise(value: &Value, path: &str) -> Result<Value, Error> {
    match value {
        Value::Object(map) => {
            let mut out = BTreeMap::new();
            for (key, item) in map {
                if !key.is_ascii() {
                    return Err(Error::new(path, Kind::NonAsciiKey(key.clone())));
                }
                out.insert(key.clone(), normalise(item, &format!("{path}.{key}"))?);
            }
            Ok(Value::Object(out))
        }
        Value::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for (index, item) in items.iter().enumerate() {
                out.push(normalise(item, &format!("{path}[{index}]"))?);
            }
            Ok(Value::Array(out))
        }
        Value::Float(f) => Err(Error::new(path, Kind::FloatRefused(*f))),
        Value::Timestamp(text) => normalise_timestamp(text)
            .map(Value::Text)
            .map_err(|kind| Error::new(path, kind)),
        Value::Date(text) => normalise_date(text)
            .map(Value::Text)
            .map_err(|kind| Error::new(path, kind)),
        other => Ok(other.clone()),
    }
}

// --- step 3: the bytes ------------------------------------------------------

fn write_value(out: &mut String, value: &Value) -> Result<(), Error> {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Integer(i) => {
            let _ = write!(out, "{i}");
        }
        Value::UInteger(u) => {
            let _ = write!(out, "{u}");
        }
        Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_value(out, item)?;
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
                write_value(out, item)?;
            }
            out.push('}');
        }
        Value::Text(text) => write_string(out, text),
        // `normalise` has already replaced or refused these; reaching here is a bug in this crate,
        // not a property of the document, so it is a refusal rather than a panic.
        Value::Float(_) | Value::Timestamp(_) | Value::Date(_) => {
            return Err(Error::new("root", Kind::FloatRefused(f64::NAN)));
        }
    }
    Ok(())
}

/// JSON string escaping as `json.dumps(..., ensure_ascii=False)` does it: the two mandatory
/// escapes, the five short control escapes, `\u00xx` for the rest of C0, and every non-ASCII
/// character as raw UTF-8.
fn write_string(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

// --- timestamps -------------------------------------------------------------
//
// Python normalises a `datetime` through `isoformat()`: six fraction digits when there are
// microseconds, none when there are not, and a trailing `Z` only for aware values (converted to
// UTC, offset dropped). The port reproduces that, including the fraction rule, because a
// disagreement about `+02:00` versus `Z` is exactly how a signature breaks silently.

struct Civil {
    year: i64,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
    fraction: Option<String>,
}

fn two_digits(bytes: &[u8], at: usize) -> Option<u32> {
    let hi = *bytes.get(at)?;
    let lo = *bytes.get(at + 1)?;
    if !hi.is_ascii_digit() || !lo.is_ascii_digit() {
        return None;
    }
    Some(u32::from(hi - b'0') * 10 + u32::from(lo - b'0'))
}

fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        _ => 0,
    }
}

fn parse_date(text: &str) -> Option<(i64, u32, u32)> {
    let bytes = text.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    let year: i64 = text.get(0..4)?.parse().ok()?;
    let month = two_digits(bytes, 5)?;
    let day = two_digits(bytes, 8)?;
    if !(1..=12).contains(&month) || day == 0 || day > days_in_month(year, month) {
        return None;
    }
    Some((year, month, day))
}

fn parse_civil(text: &str) -> Option<Civil> {
    let bytes = text.as_bytes();
    if bytes.len() < 19 || bytes[10] != b'T' {
        return None;
    }
    let (year, month, day) = parse_date(text.get(0..10)?)?;
    let hour = two_digits(bytes, 11)?;
    let minute = two_digits(bytes, 14)?;
    let second = two_digits(bytes, 17)?;
    if bytes[13] != b':' || bytes[16] != b':' {
        return None;
    }
    if hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    Some(Civil {
        year,
        month,
        day,
        hour,
        minute,
        second,
        fraction: None,
    })
}

/// The offset in minutes, and how much of the text it consumed.
fn parse_offset(text: &str) -> Option<(i64, usize)> {
    if text == "Z" || text == "z" {
        return Some((0, 1));
    }
    let bytes = text.as_bytes();
    let sign = match bytes.first()? {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let (hours, minutes, used) = if bytes.len() >= 6 && bytes[3] == b':' {
        (two_digits(bytes, 1)?, two_digits(bytes, 4)?, 6)
    } else if bytes.len() >= 5 {
        (two_digits(bytes, 1)?, two_digits(bytes, 3)?, 5)
    } else {
        return None;
    };
    if hours > 23 || minutes > 59 {
        return None;
    }
    Some((sign * (i64::from(hours) * 60 + i64::from(minutes)), used))
}

fn render(civil: &Civil, utc: bool) -> String {
    let mut out = format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        civil.year, civil.month, civil.day, civil.hour, civil.minute, civil.second
    );
    if let Some(fraction) = &civil.fraction {
        out.push('.');
        out.push_str(fraction);
    }
    if utc {
        out.push('Z');
    }
    out
}

fn normalise_date(text: &str) -> Result<String, Kind> {
    match parse_date(text) {
        Some((year, month, day)) => Ok(format!("{year:04}-{month:02}-{day:02}")),
        None => Err(Kind::NotADate(text.to_owned())),
    }
}

fn normalise_timestamp(text: &str) -> Result<String, Kind> {
    let not_a_timestamp = || Kind::NotATimestamp(text.to_owned());
    let mut civil = parse_civil(text).ok_or_else(not_a_timestamp)?;

    // Fraction, if any, then the zone. Python writes six digits or none.
    let mut rest = &text[19..];
    if let Some(tail) = rest.strip_prefix('.') {
        let digits: String = tail.chars().take_while(char::is_ascii_digit).collect();
        if digits.is_empty() || digits.len() > 6 {
            return Err(not_a_timestamp());
        }
        let padded = format!("{digits:0<6}");
        if padded != "000000" {
            civil.fraction = Some(padded);
        }
        rest = &tail[digits.len()..];
    }

    if rest.is_empty() {
        // Naive: written as it is, with no zone invented for it.
        return Ok(render(&civil, false));
    }

    let (offset_minutes, used) = parse_offset(rest).ok_or_else(not_a_timestamp)?;
    if used != rest.len() {
        return Err(not_a_timestamp());
    }

    let days = days_from_civil(civil.year, civil.month, civil.day);
    let minutes =
        days * 1_440 + i64::from(civil.hour) * 60 + i64::from(civil.minute) - offset_minutes;
    let (days, minutes_of_day) = (minutes.div_euclid(1_440), minutes.rem_euclid(1_440));
    let (year, month, day) = civil_from_days(days);
    let utc = Civil {
        year,
        month,
        day,
        hour: u32::try_from(minutes_of_day / 60).map_err(|_| not_a_timestamp())?,
        minute: u32::try_from(minutes_of_day % 60).map_err(|_| not_a_timestamp())?,
        second: civil.second,
        fraction: civil.fraction,
    };
    Ok(render(&utc, true))
}

// Howard Hinnant's civil-date algorithms: exact, no timezone database, no leap seconds.
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let shifted_month = (i64::from(month) + 9) % 12;
    let day_of_year = (153 * shifted_month + 2) / 5 + i64::from(day) - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let days = days + 719_468;
    let era = if days >= 0 { days } else { days - 146_096 } / 146_097;
    let day_of_era = days - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = u32::try_from(day_of_year - (153 * shifted_month + 2) / 5 + 1).unwrap_or(1);
    let month = u32::try_from(if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    })
    .unwrap_or(1);
    (if month <= 2 { year + 1 } else { year }, month, day)
}
