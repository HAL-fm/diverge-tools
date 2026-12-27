//! Timestamps: four textual shapes the payloads use, normalised to one UTC instant, and an honest
//! `None` for a time nobody stated.
//!
//! A record carries [`crate::Record::created_at`] as an `Option<Timestamp>`. This module is why that
//! is an `Option`: the reference reached for the wall clock when a payload carried no readable time,
//! which made the same payload parse to a different record on every run. There is no clock in this
//! crate, so an absent or unreadable time stays absent, and [`crate::ingest_posts`] reports when the
//! snapshot was taken as a separate value the caller supplies.
//!
//! # The accepted shapes, tried in this order
//!
//! ```text
//! ISO 8601    YYYY-MM-DD(THH:MM(:SS(.|,fraction)?)?)?((Z)|((+|-)HH(:?MM)?))?
//! RFC 2822    [Www,] (dd Mmm yyyy|Mmm dd) HH:MM(:SS)? (zone)? (yyyy)?     day first or month first
//! ```
//!
//! The two orders are what a syndicated item and a feed item each write: `Mon, 16 Mar 2026 14:30:00
//! GMT` is day first, `Wed Oct 10 20:19:24 +0000 2018` is month first with the year at the end. Each
//! attempt is judged on its own result - a parse either produced an instant or it did not - and the
//! first instant wins. The reference decided whether to try its second grammar by comparing the
//! first attempt's answer to the clock, which never matched, so its second grammar was dead code.
//!
//! # What is refused, and what a refusal means
//!
//! `None` for: an empty string, anything that matches neither grammar, a month or day the calendar
//! does not have, an hour above 23, a minute or second above 59, an offset above 23:59, a fraction
//! longer than nine digits, a year that is not four digits, and a zone that is neither a numeric
//! offset nor one of `GMT`, `UTC`, `UT` and `Z`. A refused time is not an error: the record keeps
//! its identity and says the time is unknown. An absent zone means UTC, which is stated rather than
//! assumed, and so does a bare date, which means midnight.
//!
//! Two shapes the reference accepted are refused here: an ISO week date (`2026-W01-1`) and an hour
//! of 24, which the reference rolled into the next day. Neither is an instant the sources emit.

use std::fmt;

const SECONDS_PER_DAY: i64 = 86_400;

/// The last year this crate will represent.
///
/// A four-digit year field cannot exceed it; the bound also covers the other grammar, so both paths
/// meet the same ceiling before any arithmetic runs.
const MAX_YEAR: i64 = 9_999;

/// The most digits a single field may carry.
///
/// A four-digit year and a two-digit day are the widest fields either grammar reads. The bound is
/// what turns an absurd payload into an unknown time rather than an overflow.
const MAX_DIGITS: usize = 6;

/// An instant, in UTC, to microsecond precision.
///
/// Ordering is by instant, so a list sorted by `created_at` is sorted by time regardless of the zone
/// each source wrote.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Timestamp {
    seconds: i64,
    micros: u32,
}

impl Timestamp {
    /// An instant from whole seconds since the epoch and a microsecond remainder.
    ///
    /// `None` when the remainder is not a valid part of a second.
    #[must_use]
    pub const fn from_parts(seconds: i64, micros: u32) -> Option<Self> {
        if micros < 1_000_000 {
            Some(Self { seconds, micros })
        } else {
            None
        }
    }

    /// An instant from whole seconds since the epoch.
    #[must_use]
    pub const fn from_unix_seconds(seconds: i64) -> Self {
        Self { seconds, micros: 0 }
    }

    /// Whole seconds since the Unix epoch, floored.
    #[must_use]
    pub const fn seconds(&self) -> i64 {
        self.seconds
    }

    /// The microsecond remainder of the second, 0 to 999_999.
    #[must_use]
    pub const fn micros(&self) -> u32 {
        self.micros
    }

    /// Parse one textual instant.
    ///
    /// There is no error type: an instant this crate cannot read is `None`, because a caller's
    /// choice is to keep the record with no time or to skip it, and both are cheaper than a refusal
    /// code the caller then has to swallow.
    ///
    /// Surrounding whitespace is ignored; nothing else is normalised, so a shape the grammar does
    /// not name is refused rather than repaired.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return None;
        }
        parse_iso(trimmed).or_else(|| parse_rfc2822(trimmed))
    }

    /// Render the instant as RFC 3339 in UTC, with microseconds only when they are not zero.
    ///
    /// This is the shape the reference printed, so a recorded vector and a fresh run compare as
    /// text.
    #[must_use]
    pub fn to_rfc3339(&self) -> String {
        let days = self.seconds.div_euclid(SECONDS_PER_DAY);
        let remainder = self.seconds.rem_euclid(SECONDS_PER_DAY);
        let (year, month, day) = civil_from_days(days);
        let hour = remainder / 3_600;
        let minute = (remainder % 3_600) / 60;
        let second = remainder % 60;
        let mut out = format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}");
        if self.micros > 0 {
            out.push_str(&format!(".{:06}", self.micros));
        }
        out.push_str("+00:00");
        out
    }
}

impl fmt::Display for Timestamp {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.to_rfc3339())
    }
}

/// The ISO 8601 subset.
fn parse_iso(text: &str) -> Option<Timestamp> {
    let bytes = text.as_bytes();
    let mut at = 0_usize;

    let year = take_digits(bytes, &mut at, 4)?;
    take_byte(bytes, &mut at, b'-')?;
    let month = take_digits(bytes, &mut at, 2)?;
    take_byte(bytes, &mut at, b'-')?;
    let day = take_digits(bytes, &mut at, 2)?;

    let mut hour = 0;
    let mut minute = 0;
    let mut second = 0;
    let mut micros = 0;
    let mut offset = 0;

    if at < bytes.len() {
        match bytes[at] {
            b'T' | b't' | b' ' => at += 1,
            _ => return None,
        }
        hour = take_digits(bytes, &mut at, 2)?;
        take_byte(bytes, &mut at, b':')?;
        minute = take_digits(bytes, &mut at, 2)?;
        if at < bytes.len() && bytes[at] == b':' {
            at += 1;
            second = take_digits(bytes, &mut at, 2)?;
            if at < bytes.len() && (bytes[at] == b'.' || bytes[at] == b',') {
                at += 1;
                micros = take_fraction(bytes, &mut at)?;
            }
        }
        if at < bytes.len() {
            offset = match bytes[at] {
                b'Z' => {
                    at += 1;
                    0
                }
                b'+' | b'-' => take_offset(bytes, &mut at)?,
                _ => return None,
            };
        }
    }
    if at != bytes.len() {
        return None;
    }
    assemble((year, month, day), (hour, minute, second, micros), offset)
}

/// RFC 2822 with the weekday optional, in the day-first and month-first orders the sources write.
fn parse_rfc2822(text: &str) -> Option<Timestamp> {
    let mut tokens = text.split_whitespace().collect::<Vec<&str>>();
    if let Some(first) = tokens.first() {
        let name = first.strip_suffix(',').unwrap_or(first);
        if is_weekday(name) {
            tokens.remove(0);
        }
    }

    let (day, month, year, time, zone) = match tokens.first().and_then(|first| month_number(first))
    {
        // Month first: `Mmm dd HH:MM[:SS] [zone] yyyy`.
        Some(month) => match *tokens.as_slice() {
            [_, day, time, year] => (day, month, year, time, "UTC"),
            [_, day, time, zone, year] => (day, month, year, time, zone),
            _ => return None,
        },
        // Day first: `dd Mmm yyyy HH:MM[:SS] [zone]`.
        None => match *tokens.as_slice() {
            [day, mon, year, time] => (day, month_number(mon)?, year, time, "UTC"),
            [day, mon, year, time, zone] => (day, month_number(mon)?, year, time, zone),
            _ => return None,
        },
    };

    let day = number(day)?;
    let year = year_number(year)?;
    let (hour, minute, second, micros) = parse_time(time)?;
    let offset = parse_zone(zone)?;
    assemble((year, month, day), (hour, minute, second, micros), offset)
}

/// Validate the fields and turn them into an instant.
fn assemble(
    date: (i64, i64, i64),
    clock: (i64, i64, i64, u32),
    offset_seconds: i64,
) -> Option<Timestamp> {
    let (year, month, day) = date;
    let (hour, minute, second, micros) = clock;
    if !(0..=MAX_YEAR).contains(&year) {
        return None;
    }
    if !(1..=12).contains(&month) {
        return None;
    }
    if day < 1 || day > days_in_month(year, month) {
        return None;
    }
    if hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    // Checked rather than trusted: the fields are bounded above, but the product is arithmetic on a
    // caller's payload, and an instant this crate cannot represent is an unknown time, not a wrapped
    // one. Unchecked, a year far outside the calendar panicked in debug and answered a negative-year
    // instant in release.
    let seconds = days_from_civil(year, month, day)
        .checked_mul(SECONDS_PER_DAY)?
        .checked_add(hour.checked_mul(3_600)?)?
        .checked_add(minute.checked_mul(60)?)?
        .checked_add(second)?
        .checked_sub(offset_seconds)?;
    Timestamp::from_parts(seconds, micros)
}

fn month_number(name: &str) -> Option<i64> {
    const MONTHS: [&str; 12] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let lowered = name.to_ascii_lowercase();
    let head = lowered.get(..3)?;
    MONTHS
        .iter()
        .position(|month| *month == head)
        .map(|index| index as i64 + 1)
}

fn is_weekday(name: &str) -> bool {
    const DAYS: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];
    name.get(..3)
        .map(|head| head.to_ascii_lowercase())
        .is_some_and(|head| DAYS.contains(&head.as_str()))
}

/// `HH:MM`, `HH:MM:SS` or `HH:MM:SS.fraction`.
fn parse_time(text: &str) -> Option<(i64, i64, i64, u32)> {
    let bytes = text.as_bytes();
    let mut at = 0_usize;
    let hour = take_digits(bytes, &mut at, 2)?;
    take_byte(bytes, &mut at, b':')?;
    let minute = take_digits(bytes, &mut at, 2)?;
    let mut second = 0;
    let mut micros = 0;
    if at < bytes.len() && bytes[at] == b':' {
        at += 1;
        second = take_digits(bytes, &mut at, 2)?;
        if at < bytes.len() && (bytes[at] == b'.' || bytes[at] == b',') {
            at += 1;
            micros = take_fraction(bytes, &mut at)?;
        }
    }
    if at != bytes.len() {
        return None;
    }
    Some((hour, minute, second, micros))
}

/// A zone as an offset in seconds east of UTC.
///
/// The names are the three the format allows to mean UTC; every other alphabetic zone is refused
/// rather than mapped through a table this crate would have to keep current.
fn parse_zone(text: &str) -> Option<i64> {
    let lowered = text.to_ascii_lowercase();
    match lowered.as_str() {
        "gmt" | "utc" | "ut" | "z" => return Some(0),
        _ => {}
    }
    let bytes = text.as_bytes();
    if bytes.is_empty() || (bytes[0] != b'+' && bytes[0] != b'-') {
        return None;
    }
    let mut at = 0_usize;
    take_offset(bytes, &mut at)
}

/// `+HH:MM` or `+HHMM`, already positioned on the sign, leaving `at` past the offset.
fn take_offset(bytes: &[u8], at: &mut usize) -> Option<i64> {
    let negative = *bytes.get(*at)? == b'-';
    *at += 1;
    let hour = take_digits(bytes, at, 2)?;
    let mut minute = 0;
    if *at < bytes.len() && bytes[*at] == b':' {
        *at += 1;
        minute = take_digits(bytes, at, 2)?;
    } else if *at < bytes.len() {
        minute = take_digits(bytes, at, 2)?;
    }
    if hour > 23 || minute > 59 {
        return None;
    }
    let magnitude = hour * 3_600 + minute * 60;
    Some(if negative { -magnitude } else { magnitude })
}

fn number(text: &str) -> Option<i64> {
    if text.is_empty() || text.len() > MAX_DIGITS {
        return None;
    }
    let mut value = 0_i64;
    for byte in text.bytes() {
        if !byte.is_ascii_digit() {
            return None;
        }
        value = value.checked_mul(10)?.checked_add(i64::from(byte - b'0'))?;
    }
    Some(value)
}

/// A year field: four digits, and nothing else.
///
/// [`number`] would happily read `12345`, and the module's stated rule is that a year which is not
/// four digits is refused, so the length is checked here rather than only bounded in [`assemble`].
fn year_number(text: &str) -> Option<i64> {
    if text.len() != 4 {
        return None;
    }
    number(text)
}

fn take_byte(bytes: &[u8], at: &mut usize, expected: u8) -> Option<()> {
    if *at < bytes.len() && bytes[*at] == expected {
        *at += 1;
        Some(())
    } else {
        None
    }
}

fn take_digits(bytes: &[u8], at: &mut usize, count: usize) -> Option<i64> {
    if *at + count > bytes.len() {
        return None;
    }
    let mut value = 0_i64;
    for index in 0..count {
        let byte = bytes[*at + index];
        if !byte.is_ascii_digit() {
            return None;
        }
        value = value * 10 + i64::from(byte - b'0');
    }
    *at += count;
    Some(value)
}

/// One to nine fraction digits, truncated to microseconds.
fn take_fraction(bytes: &[u8], at: &mut usize) -> Option<u32> {
    let mut digits = 0_usize;
    let mut value = 0_u32;
    while *at < bytes.len() && bytes[*at].is_ascii_digit() {
        if digits == 9 {
            return None;
        }
        if digits < 6 {
            value = value * 10 + u32::from(bytes[*at] - b'0');
        }
        digits += 1;
        *at += 1;
    }
    if digits == 0 {
        return None;
    }
    for _ in digits..6 {
        value *= 10;
    }
    Some(value)
}

const fn is_leap(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

const fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap(year) => 29,
        2 => 28,
        _ => 0,
    }
}

/// Days from the civil date to 1970-01-01, by the proleptic Gregorian count.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let month_prime = (month + 9) % 12;
    let day_of_year = (153 * month_prime + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// The civil date a day count from 1970-01-01 names.
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let shifted = days + 719_468;
    let era = if shifted >= 0 {
        shifted
    } else {
        shifted - 146_096
    } / 146_097;
    let day_of_era = shifted - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    };
    let year = if month <= 2 { year + 1 } else { year };
    (year, month, day)
}
