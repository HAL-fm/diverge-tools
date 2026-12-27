//! An instant, as whole seconds since the Unix epoch, and its one rendering.
//!
//! The crate holds no clock. Every instant in it is a number the caller supplied, usually because a
//! source reported when a post was published. Comparisons are numeric, never textual, so two
//! spellings of the same moment cannot sort apart; [`Display`](fmt::Display) renders one spelling,
//! the proleptic Gregorian UTC form `YYYY-MM-DDTHH:MM:SSZ`, so a timeline renders the same bytes
//! whichever way the source wrote the time.

use std::fmt;

/// A moment, in whole seconds since the Unix epoch, UTC.
///
/// Whole seconds rather than a float: a sort that has to be reproducible cannot be built on a value
/// that rounds. A tie is a real tie, and the timeline resolves it with a stated key rather than by
/// losing precision somewhere else.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Instant {
    seconds: i64,
}

impl Instant {
    /// An instant, in whole seconds since the Unix epoch. Negative values are before it.
    #[must_use]
    pub const fn from_seconds(seconds: i64) -> Self {
        Self { seconds }
    }

    /// The instant in whole seconds since the Unix epoch.
    #[must_use]
    pub const fn seconds(self) -> i64 {
        self.seconds
    }

    /// Whether this instant is strictly earlier than another one.
    #[must_use]
    pub const fn is_before(self, other: Self) -> bool {
        self.seconds < other.seconds
    }

    /// This instant moved by a number of seconds, saturating at the ends of the range.
    #[must_use]
    pub const fn plus_seconds(self, delta: i64) -> Self {
        Self {
            seconds: self.seconds.saturating_add(delta),
        }
    }
}

impl fmt::Display for Instant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let days = self.seconds.div_euclid(86_400);
        let of_day = self.seconds.rem_euclid(86_400);
        let (year, month, day) = civil_from_days(days);
        let hour = of_day / 3_600;
        let minute = (of_day % 3_600) / 60;
        let second = of_day % 60;
        write!(
            f,
            "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z"
        )
    }
}

/// The proleptic Gregorian date for a count of days since 1970-01-01, after Howard Hinnant's
/// `civil_from_days`. Integer arithmetic only, so the same day answers the same date everywhere.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let march_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * march_month + 2) / 5 + 1;
    let month = if march_month < 10 {
        march_month + 3
    } else {
        march_month - 9
    };
    let year = if month <= 2 { year + 1 } else { year };
    (year, month as u32, day as u32)
}
