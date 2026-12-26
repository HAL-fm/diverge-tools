//! Instants, and the one textual shape they are read from.
//!
//! There is no clock in this crate. A [`Timestamp`] is either supplied by the caller or parsed
//! from text a measurement carried, and the only text this crate accepts is the UTC instant shape a
//! collector writes: `YYYY-MM-DDTHH:MM:SSZ`, optionally with a `+00:00` offset in place of the `Z`.
//! Offsets other than zero are refused rather than converted, because converting one is arithmetic
//! nobody asked this crate to do, and a wrong conversion would move every window silently.
//!
//! Parsing is strict on purpose. A timestamp that is nearly right is not evidence, and the failure
//! is reported with the text that failed rather than swallowed into a default: see
//! [`Freshness`](crate::Freshness), where an unreadable timestamp is one of the ways a measurement
//! stops being evidence.

use std::fmt;

/// The number of seconds in a day.
const SECONDS_PER_DAY: i64 = 86_400;

/// An instant, in whole seconds since the Unix epoch, in UTC.
///
/// Whole seconds, because that is the resolution every timestamp this crate reads carries. The
/// ordering is chronological and the [`Display`](fmt::Display) form is the same shape [`parse`]
/// accepts, so an instant that was parsed round-trips through text and back.
///
/// [`parse`]: Timestamp::parse
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Timestamp {
    secs: i64,
}

impl Timestamp {
    /// The Unix epoch.
    pub const EPOCH: Self = Self { secs: 0 };

    /// An instant at whole seconds since the Unix epoch.
    #[must_use]
    pub const fn from_secs(secs: i64) -> Self {
        Self { secs }
    }

    /// Whole seconds since the Unix epoch.
    #[must_use]
    pub const fn secs(self) -> i64 {
        self.secs
    }

    /// This instant moved by `delta` seconds, saturating at the ends of the range.
    #[must_use]
    pub const fn plus_secs(self, delta: i64) -> Self {
        Self {
            secs: self.secs.saturating_add(delta),
        }
    }

    /// Whether this instant is strictly before `other`.
    #[must_use]
    pub const fn is_before(self, other: Self) -> bool {
        self.secs < other.secs
    }

    /// How many whole seconds lie between `self` and `now`, saturating at zero.
    ///
    /// An instant after `now` has no age; that case is not an age at all but a disagreement about
    /// the time, and [`Freshness`](crate::Freshness) reports it as its own reason rather than
    /// calling it zero.
    #[must_use]
    pub const fn age_secs(self, now: Self) -> i64 {
        let age = now.secs.saturating_sub(self.secs);
        if age < 0 { 0 } else { age }
    }

    /// Read a UTC instant from text.
    ///
    /// Accepted: `YYYY-MM-DDTHH:MM:SSZ` and `YYYY-MM-DDTHH:MM:SS+00:00`.
    ///
    /// Refused, each with its own reason: a missing or non-UTC offset, a shape that is not exactly
    /// four-two-two digits and two colons, an hour, minute or second outside its range, a date that
    /// does not exist (`2026-02-30`), and a leap second, which this crate cannot place on its
    /// timeline without a table it does not have.
    ///
    /// # Errors
    ///
    /// [`TimestampFault`] carrying the text and the reason.
    pub fn parse(text: &str) -> Result<Self, TimestampFault> {
        let body = text
            .strip_suffix('Z')
            .or_else(|| text.strip_suffix("+00:00"))
            .ok_or_else(|| {
                fault(
                    text,
                    "it does not end in `Z` or `+00:00`, so which instant it names is unknown",
                )
            })?;

        let bytes = body.as_bytes();
        if bytes.len() != 19 {
            return Err(fault(
                text,
                "it is not `YYYY-MM-DDTHH:MM:SS` followed by an offset",
            ));
        }
        let separators = [(4, b'-'), (7, b'-'), (10, b'T'), (13, b':'), (16, b':')];
        for (index, expected) in separators {
            if bytes.get(index).copied() != Some(expected) {
                return Err(fault(
                    text,
                    "it is not `YYYY-MM-DDTHH:MM:SS`: a separator is in the wrong place",
                ));
            }
        }

        let not_digits = || fault(text, "every field must be digits");
        let year = number(&bytes[0..4]).ok_or_else(not_digits)?;
        let month = number(&bytes[5..7]).ok_or_else(not_digits)?;
        let day = number(&bytes[8..10]).ok_or_else(not_digits)?;
        let hour = number(&bytes[11..13]).ok_or_else(not_digits)?;
        let minute = number(&bytes[14..16]).ok_or_else(not_digits)?;
        let second = number(&bytes[17..19]).ok_or_else(not_digits)?;

        if !(1..=12).contains(&month) {
            return Err(fault(text, "the month is outside 01..=12"));
        }
        if hour > 23 {
            return Err(fault(text, "the hour is outside 00..=23"));
        }
        if minute > 59 {
            return Err(fault(text, "the minute is outside 00..=59"));
        }
        if second > 59 {
            return Err(fault(
                text,
                "the second is outside 00..=59; a leap second is not an instant this crate places",
            ));
        }

        let days = days_from_civil(year, month, day);
        if civil_from_days(days) != (year, month, day) {
            return Err(fault(text, "that calendar date does not exist"));
        }
        Ok(Self {
            secs: days * SECONDS_PER_DAY + hour * 3_600 + minute * 60 + second,
        })
    }
}

impl fmt::Display for Timestamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (year, month, day) = civil_from_days(self.secs.div_euclid(SECONDS_PER_DAY));
        let rest = self.secs.rem_euclid(SECONDS_PER_DAY);
        write!(
            f,
            "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
            rest / 3_600,
            (rest % 3_600) / 60,
            rest % 60
        )
    }
}

/// Text that is not a UTC instant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimestampFault {
    found: String,
    problem: &'static str,
}

impl TimestampFault {
    /// A fault for an instant that was never written.
    pub(crate) fn missing() -> Self {
        Self {
            found: String::new(),
            problem: "nothing said when it was measured",
        }
    }

    /// A stable code for this fault: `"unreadable_timestamp"`.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        "unreadable_timestamp"
    }

    /// The text that was read.
    #[must_use]
    pub fn found(&self) -> &str {
        &self.found
    }

    /// What was wrong with it.
    #[must_use]
    pub const fn problem(&self) -> &'static str {
        self.problem
    }
}

impl fmt::Display for TimestampFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.found.is_empty() {
            write!(f, "no timestamp: {}", self.problem)
        } else {
            write!(f, "{} is not a UTC instant: {}", self.found, self.problem)
        }
    }
}

impl std::error::Error for TimestampFault {}

fn fault(found: &str, problem: &'static str) -> TimestampFault {
    TimestampFault {
        found: found.to_owned(),
        problem,
    }
}

/// A fixed-width run of ASCII digits as a number.
fn number(slice: &[u8]) -> Option<i64> {
    let mut value = 0i64;
    for byte in slice {
        let digit = byte.checked_sub(b'0')?;
        if digit > 9 {
            return None;
        }
        value = value * 10 + i64::from(digit);
    }
    Some(value)
}

/// Days since 1970-01-01 for a proleptic Gregorian date.
///
/// The standard civil-date shift, valid for the whole range this crate formats. It is used together
/// with [`civil_from_days`] as a round trip: a date that does not survive the return trip does not
/// exist, which is what refuses `2026-02-30` without a month-length table.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let shifted_month = (month + 9) % 12;
    let day_of_year = (153 * shifted_month + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// The proleptic Gregorian date for a number of days since 1970-01-01.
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
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    (if month <= 2 { year + 1 } else { year }, month, day)
}
