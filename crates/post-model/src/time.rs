//! Timestamps arrive as text and stay text: this crate owns no clock.
//!
//! [`parse`] is the only place a timestamp is read. It is a structural RFC 3339 check - a real
//! calendar date, a real time of day, an optional fraction, and a mandatory offset - and it refuses
//! rather than normalises, because a post whose instant nobody can parse is a post whose position in
//! a timeline is a guess.
//!
//! # Why this crate converts, when a sibling crate does not
//!
//! A merge that puts the newest post first needs an order, and an order over timestamp *text* is
//! wrong the moment two posts carry different offsets: `2026-12-26T12:00:00+02:00` is older than
//! `2026-12-26T10:30:00Z`, and sorting the strings says otherwise. So [`parse`] also yields an
//! instant, under one stated rule: proleptic Gregorian days, no leap seconds (an RFC 3339 timestamp
//! of `:60` is refused rather than mapped onto the following day), and a fraction read to
//! nanoseconds with anything finer refused. The rule is fixed here rather than delegated to a
//! system clock, so the same two posts always order the same way on every host.

use crate::Error;

/// An instant, as a count of seconds and nanoseconds since the Unix epoch, UTC.
///
/// Ordering is derived, so two posts can be compared without a calendar in the caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Stamp {
    /// Whole seconds since 1970-01-01T00:00:00Z, negative before it.
    pub(crate) seconds: i64,
    /// The fraction of that second, in nanoseconds.
    pub(crate) nanos: u32,
}

/// Read a timestamp, yielding its instant.
///
/// # Errors
///
/// [`Error::InvalidTimestamp`], naming the field, the text and the first thing wrong with it.
pub(crate) fn parse(field: &'static str, text: &str) -> Result<Stamp, Error> {
    let bad = |problem: &'static str| Error::InvalidTimestamp {
        field,
        text: text.to_owned(),
        problem,
    };
    let bytes = text.as_bytes();
    if bytes.len() < 20 {
        return Err(bad("shorter than a full date and time"));
    }
    for (index, expected) in [(4, b'-'), (7, b'-'), (10, b'T'), (13, b':'), (16, b':')] {
        if bytes.get(index) != Some(&expected) {
            return Err(bad("not shaped like YYYY-MM-DDTHH:MM:SS"));
        }
    }
    let digits = |from: usize, to: usize| -> Result<i64, Error> {
        let mut value = 0_i64;
        for byte in bytes.get(from..to).ok_or_else(|| bad("truncated"))? {
            if !byte.is_ascii_digit() {
                return Err(bad("a date or time field is not a number"));
            }
            value = value * 10 + i64::from(byte - b'0');
        }
        Ok(value)
    };
    let (year, month, day) = (digits(0, 4)?, digits(5, 7)?, digits(8, 10)?);
    let (hour, minute, second) = (digits(11, 13)?, digits(14, 16)?, digits(17, 19)?);
    if !(1..=12).contains(&month) {
        return Err(bad("month is not 1..=12"));
    }
    if day < 1 || day > i64::from(days_in_month(year, month as u32)) {
        return Err(bad("day does not exist in that month"));
    }
    if hour > 23 || minute > 59 || second > 59 {
        return Err(bad("time of day is out of range"));
    }
    // An optional fraction, then an offset. A timestamp with no offset is not RFC 3339: local time
    // is not a fact about the record, it is a fact about the machine that wrote it.
    let mut index = 19;
    let mut nanos = 0_u32;
    if bytes.get(index) == Some(&b'.') {
        index += 1;
        let start = index;
        while bytes.get(index).is_some_and(|byte| byte.is_ascii_digit()) {
            index += 1;
        }
        let written = index - start;
        if written == 0 || written > 9 {
            return Err(bad(
                "fractional seconds are empty or longer than nanoseconds",
            ));
        }
        let value = digits(start, index)?;
        // `written` is 1..=9 and `value` is below 10^written, so this neither wraps nor loses a
        // digit.
        nanos = (value as u32) * 10_u32.pow(9 - written as u32);
    }
    let offset_seconds = match bytes.get(index) {
        Some(b'Z') if index + 1 == bytes.len() => 0,
        Some(b'+' | b'-') => {
            if index + 6 != bytes.len() || bytes.get(index + 3) != Some(&b':') {
                return Err(bad("offset is not shaped like +HH:MM"));
            }
            let hours = digits(index + 1, index + 3)?;
            let minutes = digits(index + 4, index + 6)?;
            if hours > 23 || minutes > 59 {
                return Err(bad("offset is out of range"));
            }
            let magnitude = hours * 3600 + minutes * 60;
            if bytes.get(index) == Some(&b'-') {
                -magnitude
            } else {
                magnitude
            }
        }
        Some(b'Z') => return Err(bad("a trailing Z must end the text")),
        _ => return Err(bad("no UTC designator and no numeric offset")),
    };
    let seconds = days_from_civil(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second
        - offset_seconds;
    Ok(Stamp { seconds, nanos })
}

/// Check a timestamp without keeping its instant.
///
/// # Errors
///
/// As [`parse`].
pub(crate) fn check(field: &'static str, text: &str) -> Result<(), Error> {
    parse(field, text).map(|_| ())
}

/// The proleptic Gregorian day number of a civil date, counting from 1970-01-01.
///
/// Howard Hinnant's `days_from_civil`: exact for every year RFC 3339 can spell, with no table and
/// no dependency.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let shifted_month = (month + 9) % 12;
    let day_of_year = (153 * shifted_month + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        2 => 28,
        _ => 0,
    }
}
