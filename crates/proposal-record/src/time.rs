//! The instant a record happened, supplied by the caller and checked for shape.
//!
//! The reference stamps the record from the machine's clock (`process`, line 121) and then stamps
//! the result file name from the clock again (line 134); two records in the same microsecond would
//! share a file name. There is no clock in this crate: the caller says when it happened, and names
//! its own file (gotcha 8).
//!
//! The instant is kept as the caller wrote it -- this crate has no date library and does not
//! normalise one rendering of an instant into another -- but it is not taken on trust either: it
//! must have RFC 3339 shape. The shape is checked, the calendar is not, because saying that
//! February has 28 days is a date library's job. A `2026-02-30T00:00:00Z` has valid shape and is
//! the caller's mistake to make.

use crate::refusal::{Code, Refusal};

/// The longest instant this crate accepts.
pub const MAX_LENGTH: usize = 40;

/// When a record happened, as the caller supplied it.
///
/// Two records are identical only when their instants are identical text: the crate compares the
/// field, never a parsed form of it. A caller that wants two equal instants to compare equal must
/// render them the same way, which is the same requirement a file name or a log line already has.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Timestamp(String);

impl Timestamp {
    /// Accept an instant with RFC 3339 shape: `YYYY-MM-DDThh:mm:ss`, an optional fraction of up to
    /// nine digits, and a `Z` or a `+hh:mm`/`-hh:mm` offset.
    pub fn parse(text: &str) -> Result<Self, Refusal> {
        if text.len() > MAX_LENGTH {
            return Err(Refusal::new(
                Code::TimestampTooLong,
                format!("an instant may be at most {MAX_LENGTH} bytes"),
            ));
        }
        if !reads_as_instant(text.as_bytes()) {
            return Err(Refusal::new(
                Code::TimestampNotInstant,
                format!("{text:?} is not an RFC 3339 instant such as 2026-01-02T03:04:05Z"),
            ));
        }
        Ok(Self(text.to_owned()))
    }

    /// The instant, exactly as supplied.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for Timestamp {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// `YYYY-MM-DDThh:mm:ss[.fff...](Z|(+|-)hh:mm)`, with each component's range checked.
fn reads_as_instant(bytes: &[u8]) -> bool {
    let Some(_year) = digits(bytes, 0, 4) else {
        return false;
    };
    let Some(month) = digits(bytes, 5, 2) else {
        return false;
    };
    let Some(day) = digits(bytes, 8, 2) else {
        return false;
    };
    let Some(hour) = digits(bytes, 11, 2) else {
        return false;
    };
    let Some(minute) = digits(bytes, 14, 2) else {
        return false;
    };
    let Some(second) = digits(bytes, 17, 2) else {
        return false;
    };
    let separators_hold = at(bytes, 4) == Some(b'-')
        && at(bytes, 7) == Some(b'-')
        && matches!(at(bytes, 10), Some(b'T' | b't'))
        && at(bytes, 13) == Some(b':')
        && at(bytes, 16) == Some(b':');
    if !separators_hold {
        return false;
    }
    let ranges_hold = (1..=12).contains(&month)
        && (1..=31).contains(&day)
        && hour <= 23
        && minute <= 59
        && second <= 60;
    if !ranges_hold {
        return false;
    }
    reads_zone(bytes, 19)
}

/// `width` digits at `at`, as a number.
fn digits(bytes: &[u8], from: usize, width: usize) -> Option<u32> {
    let mut value: u32 = 0;
    let mut index = 0;
    while index < width {
        let position = from.checked_add(index)?;
        let byte = at(bytes, position)?;
        if !byte.is_ascii_digit() {
            return None;
        }
        value = value.checked_mul(10)?.checked_add(u32::from(byte - b'0'))?;
        index += 1;
    }
    Some(value)
}

/// The fraction, if any, then the zone, and then the end of the string.
fn reads_zone(bytes: &[u8], at_start: usize) -> bool {
    let mut cursor = at_start;
    if at(bytes, cursor) == Some(b'.') {
        let Some(after_dot) = cursor.checked_add(1) else {
            return false;
        };
        cursor = after_dot;
        let mut fraction_digits = 0;
        while let Some(byte) = at(bytes, cursor) {
            if !byte.is_ascii_digit() {
                break;
            }
            fraction_digits += 1;
            if fraction_digits > 9 {
                return false;
            }
            let Some(next) = cursor.checked_add(1) else {
                return false;
            };
            cursor = next;
        }
        if fraction_digits == 0 {
            return false;
        }
    }
    match at(bytes, cursor) {
        Some(b'Z' | b'z') => {
            let Some(next) = cursor.checked_add(1) else {
                return false;
            };
            cursor = next;
        }
        Some(b'+' | b'-') => {
            let Some(offset) = cursor.checked_add(1) else {
                return false;
            };
            let Some(hours) = digits(bytes, offset, 2) else {
                return false;
            };
            let Some(colon) = offset.checked_add(2) else {
                return false;
            };
            if at(bytes, colon) != Some(b':') {
                return false;
            }
            let Some(minutes_at) = colon.checked_add(1) else {
                return false;
            };
            let Some(minutes) = digits(bytes, minutes_at, 2) else {
                return false;
            };
            if hours > 23 || minutes > 59 {
                return false;
            }
            let Some(end) = minutes_at.checked_add(2) else {
                return false;
            };
            cursor = end;
        }
        _ => return false,
    }
    cursor == bytes.len()
}

/// The byte at `position`, or `None`. Every read in this module goes through here.
fn at(bytes: &[u8], position: usize) -> Option<u8> {
    bytes.get(position).copied()
}
