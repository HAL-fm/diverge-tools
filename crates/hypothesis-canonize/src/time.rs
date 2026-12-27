//! One instant type, parsed from the text a source wrote and rendered back as ISO 8601 in UTC.
//!
//! A document's `canonized_at` is not read from a clock: it arrives as a [`Timestamp`] from the
//! caller, so the same inputs and the same instant give the same bytes. A comment's `published_at`
//! is text from a payload, and an instant this parser cannot read is `None` rather than the current
//! time, because the crate has no clock to read and a guessed instant is not evidence.
//!
//! # What [`Timestamp::parse`] accepts
//!
//! ```text
//! YYYY-MM-DD(THH:MM(:SS(.|,fraction)?)?)?((Z)|((+|-)HH(:?MM)?))?
//! ```
//!
//! The date is required and is four digits, two digits, two digits. The separator is `T`, `t` or a
//! space. A fraction is one to nine digits and is truncated to microseconds. The zone is `Z`, an
//! offset with or without a colon, or absent, and an absent zone means UTC: a naive value is read as
//! UTC, which is what the reference did and is stated here rather than assumed. Anything else - a
//! month the calendar does not have, an hour above 23, a minute or second above 59, an offset above
//! 23:59, a fraction longer than nine digits, a trailing character - is `None`.

use std::fmt;

const SECONDS_PER_DAY: i64 = 86_400;

/// An instant, in UTC, to microsecond precision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Timestamp {
    seconds: i64,
    micros: u32,
}

impl Timestamp {
    /// An instant from whole seconds since the Unix epoch and a microsecond remainder.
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

    /// Parse one textual instant, normalised to UTC.
    ///
    /// An instant this parser cannot read is `None`: a caller's choice is to skip the record or to
    /// keep it with no instant, and both are cheaper than a refusal code the caller then has to
    /// swallow.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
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
        let mut offset_seconds = 0;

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
                match bytes[at] {
                    b'Z' => at += 1,
                    b'+' | b'-' => {
                        let negative = bytes[at] == b'-';
                        at += 1;
                        let offset_hour = take_digits(bytes, &mut at, 2)?;
                        let mut offset_minute = 0;
                        if at < bytes.len() && bytes[at] == b':' {
                            at += 1;
                            offset_minute = take_digits(bytes, &mut at, 2)?;
                        } else if at < bytes.len() {
                            offset_minute = take_digits(bytes, &mut at, 2)?;
                        }
                        if offset_hour > 23 || offset_minute > 59 {
                            return None;
                        }
                        let magnitude = offset_hour * 3_600 + offset_minute * 60;
                        offset_seconds = if negative { -magnitude } else { magnitude };
                    }
                    _ => return None,
                }
            }
        }

        if at != bytes.len() {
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

        let days = days_from_civil(year, month, day);
        let seconds = days * SECONDS_PER_DAY + hour * 3_600 + minute * 60 + second - offset_seconds;
        Some(Self { seconds, micros })
    }

    /// Render the instant as ISO 8601 in UTC, with microseconds only when they are not zero.
    ///
    /// This is the shape the reference printed, so a recorded vector and a fresh run compare as
    /// text.
    #[must_use]
    pub fn to_iso8601(&self) -> String {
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
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_iso8601())
    }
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

/// Days from the civil date to 1970-01-01, by the standard proleptic Gregorian count.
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
