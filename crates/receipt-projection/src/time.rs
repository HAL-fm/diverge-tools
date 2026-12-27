//! The instant a record happened: supplied by the caller, checked for shape.
//!
//! The reference stamps every record from the machine's clock and hands the text straight to the
//! contract (`receipts.py` line 52, `activities.py` line 36). This crate has no clock: the caller
//! says when it happened, and the shapes below are the only thing the crate asserts about it
//! (gotcha 4).
//!
//! The shape is checked and the calendar is not: saying that February has 28 days is a date
//! library's job, and a `2026-02-30T00:00:00Z` has valid shape. The instant is kept as the caller
//! wrote it, because this crate does not normalise one rendering of an instant into another.

/// The longest instant this crate accepts.
pub const MAX_LENGTH: usize = 40;

/// `YYYY-MM-DDThh:mm:ss[.fff...](Z|(+|-)hh:mm)`, with each component's range checked.
///
/// This is the shape the contract's `date-time` format asks for (`config-subject.schema.json`
/// line 37, `activity.schema.json` line 47). The validator that the reference runs has no format
/// checker installed, so it accepts `yesterday`; this crate does not (gotcha 7).
#[must_use]
pub fn reads_as_instant(text: &str) -> bool {
    if text.len() > MAX_LENGTH {
        return false;
    }
    let bytes = text.as_bytes();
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

/// The byte at `position`, or `None` past the end.
fn at(bytes: &[u8], position: usize) -> Option<u8> {
    bytes.get(position).copied()
}

/// `width` digits at `from`, as a number.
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
fn reads_zone(bytes: &[u8], start: usize) -> bool {
    let mut cursor = start;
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
        Some(b'Z' | b'z') => cursor.checked_add(1) == Some(bytes.len()),
        Some(b'+' | b'-') => {
            let Some(hours) = digits(bytes, cursor.saturating_add(1), 2) else {
                return false;
            };
            let Some(minutes) = digits(bytes, cursor.saturating_add(4), 2) else {
                return false;
            };
            at(bytes, cursor.saturating_add(3)) == Some(b':')
                && hours <= 23
                && minutes <= 59
                && cursor.saturating_add(6) == bytes.len()
        }
        _ => false,
    }
}
