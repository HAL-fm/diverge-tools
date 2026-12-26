//! Timestamps, and the RFC 3339 spelling the reference parses.
//!
//! The reference parses `asOf` with Go's `time.RFC3339` layout, so this accepts the same shapes: seconds
//! precision, an optional fractional part, and either `Z` or a numeric offset. It refuses what Go refuses
//! for this layout — an impossible date, an hour of 24, a second of 60, a lowercase `z`.
//!
//! A timestamp is kept as `(seconds, nanoseconds)` since the Unix epoch rather than as a `Duration` from
//! an origin, because staleness is a *difference* and a difference between two instants before 1970 is
//! as meaningful as one after it. Ages are computed in `i128` nanoseconds: a `Duration` cannot hold a
//! negative age, and the sign is exactly what clock skew turns on.

use std::fmt;

/// An instant, to nanosecond precision, in UTC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Timestamp {
    secs: i64,
    nanos: u32,
}

impl Timestamp {
    /// An instant from whole seconds since the Unix epoch.
    #[must_use]
    pub const fn from_secs(secs: i64) -> Self {
        Self { secs, nanos: 0 }
    }

    /// The Unix epoch.
    #[must_use]
    pub const fn epoch() -> Self {
        Self { secs: 0, nanos: 0 }
    }

    /// Whole seconds since the Unix epoch.
    #[must_use]
    pub const fn secs(self) -> i64 {
        self.secs
    }

    /// The sub-second part.
    #[must_use]
    pub const fn nanos(self) -> u32 {
        self.nanos
    }

    /// This instant as nanoseconds since the epoch, wide enough that no difference overflows.
    #[must_use]
    pub const fn epoch_nanos(self) -> i128 {
        self.secs as i128 * 1_000_000_000 + self.nanos as i128
    }

    /// How far `self` is after `earlier`, in nanoseconds. Negative when `self` is earlier.
    #[must_use]
    pub const fn age_nanos(self, earlier: Self) -> i128 {
        self.epoch_nanos() - earlier.epoch_nanos()
    }

    /// Parse the RFC 3339 shape the reference parses.
    ///
    /// # Errors
    ///
    /// [`TimeError`] naming what was wrong: the length, a missing separator, an impossible date, a time
    /// out of range, or an offset that is not `Z` or `±HH:MM`.
    pub fn parse_rfc3339(text: &str) -> Result<Self, TimeError> {
        let bytes = text.as_bytes();
        // `YYYY-MM-DDTHH:MM:SS` is the shortest accepted prefix.
        if bytes.len() < 19 {
            return Err(TimeError::new(text, "shorter than YYYY-MM-DDTHH:MM:SS"));
        }
        for (index, expected) in [(4, b'-'), (7, b'-'), (10, b'T'), (13, b':'), (16, b':')] {
            if bytes.get(index) != Some(&expected) {
                return Err(TimeError::new(text, "a separator is missing or misplaced"));
            }
        }
        let digits = |from: usize, to: usize| -> Result<i64, TimeError> {
            let slice = bytes
                .get(from..to)
                .ok_or_else(|| TimeError::new(text, "a field is truncated"))?;
            let mut value = 0_i64;
            for byte in slice {
                if !byte.is_ascii_digit() {
                    return Err(TimeError::new(text, "a numeric field holds a non-digit"));
                }
                value = value * 10 + i64::from(byte - b'0');
            }
            Ok(value)
        };

        let year = digits(0, 4)?;
        let month = digits(5, 7)?;
        let day = digits(8, 10)?;
        let hour = digits(11, 13)?;
        let minute = digits(14, 16)?;
        let second = digits(17, 19)?;

        if !(1..=12).contains(&month) {
            return Err(TimeError::new(text, "month is out of range"));
        }
        let month =
            u32::try_from(month).map_err(|_| TimeError::new(text, "month is out of range"))?;
        let day_u32 =
            u32::try_from(day).map_err(|_| TimeError::new(text, "day is out of range"))?;
        if day_u32 == 0 || day_u32 > days_in_month(year, month) {
            return Err(TimeError::new(text, "day does not exist in that month"));
        }
        if hour > 23 || minute > 59 || second > 59 {
            return Err(TimeError::new(text, "time of day is out of range"));
        }

        let mut nanos: u32 = 0;
        let mut index = 19;
        if bytes.get(index) == Some(&b'.') {
            index += 1;
            let start = index;
            while bytes.get(index).is_some_and(u8::is_ascii_digit) {
                index += 1;
            }
            let digits = index - start;
            if digits == 0 || digits > 9 {
                return Err(TimeError::new(
                    text,
                    "a fractional part must be 1 to 9 digits",
                ));
            }
            let mut scale = 100_000_000_u32;
            for byte in &bytes[start..index] {
                nanos += u32::from(byte - b'0') * scale;
                scale /= 10;
            }
        }

        let offset_seconds = match bytes.get(index) {
            Some(b'Z') => {
                index += 1;
                0
            }
            Some(sign @ (b'+' | b'-')) => {
                let negative = *sign == b'-';
                let hours = digits(index + 1, index + 3)?;
                if bytes.get(index + 3) != Some(&b':') {
                    return Err(TimeError::new(text, "an offset is not HH:MM"));
                }
                let minutes = digits(index + 4, index + 6)?;
                if hours > 23 || minutes > 59 {
                    return Err(TimeError::new(text, "an offset is out of range"));
                }
                index += 6;
                let seconds = hours * 3600 + minutes * 60;
                if negative { -seconds } else { seconds }
            }
            _ => return Err(TimeError::new(text, "the timestamp has no offset")),
        };
        if index != bytes.len() {
            return Err(TimeError::new(text, "trailing characters after the offset"));
        }

        let seconds =
            days_from_civil(year, month, day_u32) * 86_400 + hour * 3600 + minute * 60 + second
                - offset_seconds;
        Ok(Self {
            secs: seconds,
            nanos,
        })
    }
}

impl fmt::Display for Timestamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Seconds precision, which is what a caller writes; the sub-second part is shown only when it is
        // there, so a whole-second instant renders the way it was written.
        let days = self.secs.div_euclid(86_400);
        let seconds = self.secs.rem_euclid(86_400);
        let (year, month, day) = civil_from_days(days);
        write!(
            f,
            "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}",
            seconds / 3600,
            (seconds % 3600) / 60,
            seconds % 60
        )?;
        if self.nanos != 0 {
            let mut fraction = format!("{:09}", self.nanos);
            while fraction.ends_with('0') {
                fraction.pop();
            }
            write!(f, ".{fraction}")?;
        }
        f.write_str("Z")
    }
}

/// Why a timestamp could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimeError {
    text: String,
    problem: &'static str,
}

impl TimeError {
    fn new(text: &str, problem: &'static str) -> Self {
        Self {
            text: text.to_owned(),
            problem,
        }
    }

    /// What was wrong.
    #[must_use]
    pub fn problem(&self) -> &'static str {
        self.problem
    }

    /// The text that was refused.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }
}

impl fmt::Display for TimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:?} is not an RFC 3339 timestamp: {}",
            self.text, self.problem
        )
    }
}

impl std::error::Error for TimeError {}

/// Whether a year is a leap year in the Gregorian calendar.
#[must_use]
pub fn is_leap_year(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

/// Days in a month, accounting for leap years.
#[must_use]
pub fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => 0,
    }
}

/// Days from 1970-01-01 to a proleptic Gregorian date (Howard Hinnant's algorithm).
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let yoe = year - era * 400;
    let month = i64::from(month);
    let doy = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The date a day number falls on (Howard Hinnant's algorithm).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (
        if month <= 2 { year + 1 } else { year },
        u32::try_from(month).unwrap_or(0),
        u32::try_from(day).unwrap_or(0),
    )
}
