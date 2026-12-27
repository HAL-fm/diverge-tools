//! The scalar shapes: an identifier, a bounded sentence, a routing prefix, an instant, a confidence.
//!
//! Each of these is validated once, at the boundary, so nothing downstream has to wonder whether a
//! value is one. The validation is narrow on purpose and the narrowness is the property:
//!
//! - a [`Token`] is one printable ASCII word with no space in it, at most
//!   [`MAX_TOKEN_LEN`] bytes. That is what an identifier, a version, a code and a name of a check all
//!   are, and none of them is a sentence, so a log line has no way to be one;
//! - a [`Text`] is printable ASCII that may hold spaces, at most [`MAX_TEXT_LEN`] bytes, for the one
//!   field that is prose: a summary a reader reads instead of re-reading a tenant's logs. It is
//!   bounded because a ledger line is bounded, and it is a value the gate wrote about its reasoning,
//!   not the reasoning's input;
//! - a [`Timestamp`] is exactly `YYYY-MM-DDTHH:MM:SSZ`, because a line records an instant the caller
//!   supplied and there is no clock in this crate to disagree with it;
//! - a [`Confidence`] is a finite number between zero and one inclusive, because that is the range a
//!   confidence is meaningful in and a value outside it is a producer's mistake, not a low
//!   confidence;
//! - a [`Prefix`] is where a line is filed, spelled by the caller: one word, no whitespace. This crate
//!   has no sink and no opinion about schemes, buckets or mounts.
//!
//! Every refusal here says which slot it was reading and what was wrong, so an operator fixes the
//! producer rather than the ledger.

use std::fmt;

use crate::Refusal;

/// The longest token a line may carry, in bytes.
pub const MAX_TOKEN_LEN: usize = 200;

/// The longest prose a line may carry, in bytes.
pub const MAX_TEXT_LEN: usize = 400;

/// The longest routing prefix a line may carry, in bytes.
pub const MAX_PREFIX_LEN: usize = 200;

/// The length of a timestamp in this crate's one spelling, in bytes.
pub const TIMESTAMP_LEN: usize = 20;

/// One printable ASCII word: an identifier, a version, a code, the name of a check.
///
/// No whitespace, no control character, no non-ASCII byte, and at most [`MAX_TOKEN_LEN`] bytes. What
/// a token is *spelled* like is the caller's business; this crate only requires that it is one word,
/// so that a line is one line.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Token(String);

impl Token {
    /// Read a token, refusing anything that is not one.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedValue`] with `field: "token"` naming the problem: it is empty, it is
    /// longer than [`MAX_TOKEN_LEN`] bytes, or it holds a space, a control character or a non-ASCII
    /// byte.
    pub fn parse(text: &str) -> Result<Self, Refusal> {
        let problem = if text.is_empty() {
            Some("it is empty")
        } else if text.len() > MAX_TOKEN_LEN {
            Some("it is longer than 200 bytes")
        } else if !text.bytes().all(|byte| (0x21..=0x7e).contains(&byte)) {
            Some("it holds a space, a control character or a non-ASCII byte")
        } else {
            None
        };
        match problem {
            Some(problem) => Err(Refusal::MalformedValue {
                field: "token",
                found: text.to_owned(),
                problem,
            }),
            None => Ok(Self(text.to_owned())),
        }
    }

    /// The token as it is spelled.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl AsRef<str> for Token {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

/// Bounded prose: printable ASCII, spaces allowed, at most [`MAX_TEXT_LEN`] bytes.
///
/// One field is prose - the summary a gate writes about its own reasoning - and a summary is bounded
/// because the line is. A control character is refused rather than escaped into the line: a line is
/// something a reader greps and a terminal prints, and a byte that either has to interpret is not one
/// of them.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Text(String);

impl Text {
    /// Read prose, refusing anything a line cannot carry.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedValue`] with `field: "text"`: it is empty, it is longer than
    /// [`MAX_TEXT_LEN`] bytes, or it holds a control character or a non-ASCII byte.
    pub fn parse(text: &str) -> Result<Self, Refusal> {
        let problem = if text.is_empty() {
            Some("it is empty")
        } else if text.len() > MAX_TEXT_LEN {
            Some("it is longer than 400 bytes")
        } else if !text.bytes().all(|byte| (0x20..=0x7e).contains(&byte)) {
            Some("it holds a control character or a non-ASCII byte")
        } else {
            None
        };
        match problem {
            Some(problem) => Err(Refusal::MalformedValue {
                field: "text",
                found: text.to_owned(),
                problem,
            }),
            None => Ok(Self(text.to_owned())),
        }
    }

    /// The prose as it is spelled.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl AsRef<str> for Text {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

/// Where a line is filed, spelled by the caller.
///
/// Opaque on purpose: this crate writes nothing and knows nothing about schemes, so a prefix is one
/// word the caller's own sink understands.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Prefix(String);

impl Prefix {
    /// Read a prefix, refusing anything that is not one word.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedValue`] with `field: "prefix"`: it is empty, it is longer than
    /// [`MAX_PREFIX_LEN`] bytes, or it holds whitespace, a control character or a non-ASCII byte.
    pub fn parse(text: &str) -> Result<Self, Refusal> {
        let problem = if text.is_empty() {
            Some("it is empty")
        } else if text.len() > MAX_PREFIX_LEN {
            Some("it is longer than 200 bytes")
        } else if !text.bytes().all(|byte| (0x21..=0x7e).contains(&byte)) {
            Some("it holds whitespace, a control character or a non-ASCII byte")
        } else {
            None
        };
        match problem {
            Some(problem) => Err(Refusal::MalformedValue {
                field: "prefix",
                found: text.to_owned(),
                problem,
            }),
            None => Ok(Self(text.to_owned())),
        }
    }

    /// The prefix as it is spelled.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Prefix {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl AsRef<str> for Prefix {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

/// An instant, in the one spelling a line carries: `YYYY-MM-DDTHH:MM:SSZ`.
///
/// The caller supplies it. There is no clock in this crate, so two runs of the same decision at the
/// same recorded instant are the same line, and nothing here can disagree with the caller about what
/// time it is.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Timestamp(String);

impl Timestamp {
    /// Read a timestamp, refusing anything that is not one.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedValue`] with `field: "timestamp"`: it is not exactly
    /// [`TIMESTAMP_LEN`] bytes of `YYYY-MM-DDTHH:MM:SSZ`, a component is not digits, or a component is
    /// out of range (month `01..=12`, day `01..=31`, hour `00..=23`, minute and second `00..=59`).
    pub fn parse(text: &str) -> Result<Self, Refusal> {
        let problem = shape_problem(text);
        match problem {
            Some(problem) => Err(Refusal::MalformedValue {
                field: "timestamp",
                found: text.to_owned(),
                problem,
            }),
            None => Ok(Self(text.to_owned())),
        }
    }

    /// The timestamp as it is spelled.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Timestamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl AsRef<str> for Timestamp {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

/// What is wrong with a timestamp, if anything.
fn shape_problem(text: &str) -> Option<&'static str> {
    let bytes = text.as_bytes();
    if bytes.len() != TIMESTAMP_LEN {
        return Some("it is not 20 bytes of YYYY-MM-DDTHH:MM:SSZ");
    }
    let separators = [
        (4, b'-'),
        (7, b'-'),
        (10, b'T'),
        (13, b':'),
        (16, b':'),
        (19, b'Z'),
    ];
    if !separators
        .iter()
        .all(|(at, expected)| bytes.get(*at) == Some(expected))
    {
        return Some("the separators of YYYY-MM-DDTHH:MM:SSZ are not where they belong");
    }
    let (Some(month), Some(day), Some(hour), Some(minute), Some(second)) = (
        two_digits(bytes, 5),
        two_digits(bytes, 8),
        two_digits(bytes, 11),
        two_digits(bytes, 14),
        two_digits(bytes, 17),
    ) else {
        return Some("a component of the timestamp is not two digits");
    };
    if !(1..=12).contains(&month) {
        return Some("the month is not 01..=12");
    }
    if !(1..=31).contains(&day) {
        return Some("the day is not 01..=31");
    }
    if hour > 23 {
        return Some("the hour is not 00..=23");
    }
    if minute > 59 || second > 59 {
        return Some("the minute or the second is not 00..=59");
    }
    if !bytes
        .get(0..4)
        .is_some_and(|year| year.iter().all(u8::is_ascii_digit))
    {
        return Some("the year is not four digits");
    }
    None
}

/// Two ASCII digits at `at`, or nothing when they are not two digits.
fn two_digits(bytes: &[u8], at: usize) -> Option<u32> {
    let slice = bytes.get(at..at + 2)?;
    let mut value = 0_u32;
    for byte in slice {
        if !byte.is_ascii_digit() {
            return None;
        }
        value = value * 10 + u32::from(byte - b'0');
    }
    Some(value)
}

/// A confidence: a finite number between zero and one inclusive.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Confidence(f64);

impl Confidence {
    /// Read a confidence, refusing a number outside the range it is meaningful in.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedValue`] with `field: "confidence"`: the number is not finite, or it is
    /// below zero or above one. It is refused rather than clamped, because a producer that reported
    /// `1.4` believes something this crate cannot repair.
    pub fn new(value: f64) -> Result<Self, Refusal> {
        if !value.is_finite() || !(0.0..=1.0).contains(&value) {
            return Err(Refusal::MalformedValue {
                field: "confidence",
                found: format!("{value}"),
                problem: "it is not a finite number between 0 and 1",
            });
        }
        Ok(Self(value))
    }

    /// The number.
    #[must_use]
    pub const fn value(&self) -> f64 {
        self.0
    }
}

impl fmt::Display for Confidence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}
